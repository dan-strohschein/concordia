// Concordia Exporter: the C++ dumps. Each returns a JSON object as text, in the shapes
// tools/unreal-exporter/schema/ixbundle-v1.schema.json describes; the Python export makes them
// canonical and writes them. Object references are listed under "references" so Python exports
// them too. Our own code, MIT OR Apache-2.0; written against Unreal's public API reference only.
// Not compiled in Concordia's CI (no Unreal there): see the README and the pre-release list.

#include "ConcordiaExportLibrary.h"

#include "ConcordiaJson.h"

#include "Components/BoxComponent.h"
#include "Components/SceneComponent.h"
#include "Components/StaticMeshComponent.h"
#include "Curves/CurveFloat.h"
#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphNode.h"
#include "EdGraph/EdGraphPin.h"
#include "Engine/Blueprint.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/StaticMesh.h"
#include "Engine/TimelineTemplate.h"
#include "K2Node_CallFunction.h"
#include "K2Node_ComponentBoundEvent.h"
#include "K2Node_Event.h"
#include "K2Node_Timeline.h"
#include "K2Node_Variable.h"
#include "Landscape.h"
#include "LandscapeEdit.h"
#include "LandscapeInfo.h"
#include "LandscapeLayerInfoObject.h"
#include "Materials/Material.h"
#include "Materials/MaterialExpression.h"
#include "Materials/MaterialInterface.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "PhysicsEngine/BodySetup.h"

using namespace ConcordiaJson;

namespace
{
	// ---- Blueprints ------------------------------------------------------------------------

	TSharedRef<FJsonObject> PinType(const FEdGraphPinType& Type)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("category"), Type.PinCategory.ToString());
		const FString Sub = Type.PinSubCategory.ToString();
		Out->SetField(TEXT("sub_category"), Sub.IsEmpty() ? MakeShared<FJsonValueNull>() : StaticCastSharedRef<FJsonValue>(MakeShared<FJsonValueString>(Sub)));
		const UObject* Object = Type.PinSubCategoryObject.Get();
		Out->SetField(TEXT("object"), Object ? StaticCastSharedRef<FJsonValue>(MakeShared<FJsonValueString>(Object->GetPathName())) : MakeShared<FJsonValueNull>());
		const TCHAR* Container = TEXT("none");
		switch (Type.ContainerType)
		{
		case EPinContainerType::Array: Container = TEXT("array"); break;
		case EPinContainerType::Set: Container = TEXT("set"); break;
		case EPinContainerType::Map: Container = TEXT("map"); break;
		default: break;
		}
		Out->SetStringField(TEXT("container"), Container);
		return Out;
	}

	TSharedRef<FJsonValue> NullableString(const FString& Value)
	{
		if (Value.IsEmpty())
		{
			return MakeShared<FJsonValueNull>();
		}
		return MakeShared<FJsonValueString>(Value);
	}

	TSharedRef<FJsonObject> Pin(const UEdGraphPin* Pin, TSet<FString>& References)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("name"), Pin->PinName.ToString());
		Out->SetStringField(TEXT("direction"), Pin->Direction == EGPD_Input ? TEXT("input") : TEXT("output"));
		Out->SetObjectField(TEXT("type"), PinType(Pin->PinType));
		FString Default = Pin->DefaultValue;
		if (Pin->DefaultObject != nullptr)
		{
			Default = AssetRef(Pin->DefaultObject);
			References.Add(Pin->DefaultObject->GetPathName());
		}
		else if (!Pin->DefaultTextValue.IsEmpty())
		{
			Default = Pin->DefaultTextValue.ToString();
		}
		Out->SetField(TEXT("default"), NullableString(Default));
		TArray<TSharedPtr<FJsonValue>> Links;
		for (const UEdGraphPin* Linked : Pin->LinkedTo)
		{
			TSharedRef<FJsonObject> Link = MakeShared<FJsonObject>();
			Link->SetStringField(TEXT("node"), Linked->GetOwningNode()->GetName());
			Link->SetStringField(TEXT("pin"), Linked->PinName.ToString());
			Links.Add(MakeShared<FJsonValueObject>(Link));
		}
		Out->SetArrayField(TEXT("links"), Links);
		return Out;
	}

	TSharedRef<FJsonValue> Member(const UClass* Parent, FName Name)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("parent"), Parent ? Parent->GetPathName() : TEXT("self"));
		Out->SetStringField(TEXT("name"), Name.ToString());
		return MakeShared<FJsonValueObject>(Out);
	}

	/** The node's member reference and class-specific fields. */
	void NodeDetails(const UEdGraphNode* Node, const TSharedRef<FJsonObject>& Out)
	{
		TSharedRef<FJsonValue> MemberValue = MakeShared<FJsonValueNull>();
		if (const UK2Node_ComponentBoundEvent* Bound = Cast<UK2Node_ComponentBoundEvent>(Node))
		{
			MemberValue = Member(Bound->DelegateOwnerClass, Bound->DelegatePropertyName);
			Out->SetStringField(TEXT("component"), Bound->ComponentPropertyName.ToString());
		}
		else if (const UK2Node_Event* Event = Cast<UK2Node_Event>(Node))
		{
			MemberValue = Member(Event->EventReference.GetMemberParentClass(), Event->EventReference.GetMemberName());
		}
		else if (const UK2Node_CallFunction* Call = Cast<UK2Node_CallFunction>(Node))
		{
			MemberValue = Member(Call->FunctionReference.GetMemberParentClass(), Call->FunctionReference.GetMemberName());
		}
		else if (const UK2Node_Variable* Variable = Cast<UK2Node_Variable>(Node))
		{
			const bool bSelf = Variable->VariableReference.IsSelfContext();
			MemberValue = Member(bSelf ? nullptr : Variable->VariableReference.GetMemberParentClass(), Variable->VariableReference.GetMemberName());
		}
		else if (const UK2Node_Timeline* Timeline = Cast<UK2Node_Timeline>(Node))
		{
			Out->SetStringField(TEXT("timeline"), Timeline->TimelineName.ToString());
		}
		Out->SetField(TEXT("member"), MemberValue);
	}

	TSharedRef<FJsonObject> GraphNode(const UEdGraphNode* Node, TSet<FString>& References)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("id"), Node->GetName());
		Out->SetStringField(TEXT("class"), Node->GetClass()->GetName());
		Out->SetArrayField(TEXT("position"), {MakeShared<FJsonValueNumber>(Node->NodePosX), MakeShared<FJsonValueNumber>(Node->NodePosY)});
		NodeDetails(Node, Out);
		TArray<TSharedPtr<FJsonValue>> Pins;
		for (const UEdGraphPin* Each : Node->Pins)
		{
			Pins.Add(MakeShared<FJsonValueObject>(Pin(Each, References)));
		}
		Out->SetArrayField(TEXT("pins"), Pins);
		return Out;
	}

	void AddGraphs(const TArray<TObjectPtr<UEdGraph>>& Graphs, const TCHAR* Kind, TArray<TSharedPtr<FJsonValue>>& Out, TSet<FString>& References)
	{
		for (const UEdGraph* Graph : Graphs)
		{
			TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
			Json->SetStringField(TEXT("name"), Graph->GetName());
			Json->SetStringField(TEXT("kind"), Kind);
			TArray<TSharedPtr<FJsonValue>> Nodes;
			for (const UEdGraphNode* Node : Graph->Nodes)
			{
				Nodes.Add(MakeShared<FJsonValueObject>(GraphNode(Node, References)));
			}
			Json->SetArrayField(TEXT("nodes"), Nodes);
			Out.Add(MakeShared<FJsonValueObject>(Json));
		}
	}

	TSharedRef<FJsonObject> ComponentTemplate(const USCS_Node* Node, TSet<FString>& References)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("name"), Node->GetVariableName().ToString());
		Out->SetStringField(TEXT("class"), Node->ComponentClass ? Node->ComponentClass->GetPathName() : FString());
		const FName Parent = Node->ParentComponentOrVariableName;
		Out->SetField(TEXT("parent"), Parent.IsNone() ? MakeShared<FJsonValueNull>() : StaticCastSharedRef<FJsonValue>(MakeShared<FJsonValueString>(Parent.ToString())));
		const USceneComponent* Scene = Cast<USceneComponent>(Node->ComponentTemplate);
		const FTransform Relative = Scene ? Scene->GetRelativeTransform() : FTransform::Identity;
		Out->SetObjectField(TEXT("relative_transform"), Transform(Relative.GetLocation(), Relative.GetRotation(), Relative.GetScale3D()));
		TSharedRef<FJsonObject> Properties = MakeShared<FJsonObject>();
		if (const UStaticMeshComponent* Mesh = Cast<UStaticMeshComponent>(Node->ComponentTemplate))
		{
			Properties->SetField(TEXT("static_mesh"), AssetRefValue(Mesh->GetStaticMesh()));
			if (Mesh->GetStaticMesh())
			{
				References.Add(Mesh->GetStaticMesh()->GetPathName());
			}
			TArray<TSharedPtr<FJsonValue>> Materials;
			for (const UMaterialInterface* Material : Mesh->OverrideMaterials)
			{
				Materials.Add(AssetRefValue(Material));
				if (Material)
				{
					References.Add(Material->GetPathName());
				}
			}
			Properties->SetArrayField(TEXT("override_materials"), Materials);
		}
		if (const UBoxComponent* Box = Cast<UBoxComponent>(Node->ComponentTemplate))
		{
			Properties->SetField(TEXT("box_extent"), Vector(Box->GetUnscaledBoxExtent()));
			Properties->SetStringField(TEXT("collision_profile_name"), Box->GetCollisionProfileName().ToString());
		}
		Out->SetObjectField(TEXT("properties"), Properties);
		return Out;
	}

	TSharedRef<FJsonObject> Variable(const FBPVariableDescription& Description)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("name"), Description.VarName.ToString());
		Out->SetObjectField(TEXT("type"), PinType(Description.VarType));
		Out->SetField(TEXT("default"), NullableString(Description.DefaultValue));
		TArray<TSharedPtr<FJsonValue>> Flags;
		if (!(Description.PropertyFlags & CPF_DisableEditOnInstance))
		{
			Flags.Add(MakeShared<FJsonValueString>(TEXT("instance_editable")));
		}
		if (Description.PropertyFlags & CPF_ExposeOnSpawn)
		{
			Flags.Add(MakeShared<FJsonValueString>(TEXT("expose_on_spawn")));
		}
		Out->SetArrayField(TEXT("flags"), Flags);
		return Out;
	}

	const TCHAR* InterpName(ERichCurveInterpMode Mode)
	{
		switch (Mode)
		{
		case RCIM_Linear: return TEXT("linear");
		case RCIM_Constant: return TEXT("constant");
		case RCIM_Cubic: return TEXT("cubic");
		default: return TEXT("none");
		}
	}

	TSharedRef<FJsonObject> Timeline(const UTimelineTemplate* Template)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("name"), Template->GetVariableName().ToString());
		Out->SetNumberField(TEXT("length"), Template->TimelineLength);
		Out->SetBoolField(TEXT("loop"), Template->bLoop);
		Out->SetBoolField(TEXT("auto_play"), Template->bAutoPlay);
		TArray<TSharedPtr<FJsonValue>> Tracks;
		for (const FTTFloatTrack& Track : Template->FloatTracks)
		{
			TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
			Json->SetStringField(TEXT("name"), Track.GetTrackName().ToString());
			Json->SetStringField(TEXT("kind"), TEXT("float"));
			TArray<TSharedPtr<FJsonValue>> Keys;
			if (Track.CurveFloat != nullptr)
			{
				for (const FRichCurveKey& Key : Track.CurveFloat->FloatCurve.GetConstRefOfKeys())
				{
					TSharedRef<FJsonObject> K = MakeShared<FJsonObject>();
					K->SetNumberField(TEXT("time"), Key.Time);
					K->SetNumberField(TEXT("value"), Key.Value);
					K->SetStringField(TEXT("interp"), InterpName(Key.InterpMode));
					// Value per second, as FRichCurveKey holds them (used by cubic keys).
					K->SetNumberField(TEXT("arrive_tangent"), Key.ArriveTangent);
					K->SetNumberField(TEXT("leave_tangent"), Key.LeaveTangent);
					Keys.Add(MakeShared<FJsonValueObject>(K));
				}
			}
			Json->SetArrayField(TEXT("keys"), Keys);
			Tracks.Add(MakeShared<FJsonValueObject>(Json));
		}
		Out->SetArrayField(TEXT("tracks"), Tracks);
		return Out;
	}

	// ---- Materials -------------------------------------------------------------------------

	TSharedRef<FJsonObject> Link(const FExpressionInput& Input)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("expression"), Input.Expression->GetName());
		Out->SetNumberField(TEXT("output"), Input.OutputIndex);
		return Out;
	}

	TSharedRef<FJsonObject> Expression(UMaterialExpression* Expression, TSet<FString>& References)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("id"), Expression->GetName());
		Out->SetStringField(TEXT("class"), Expression->GetClass()->GetName());
		Out->SetObjectField(TEXT("properties"), Properties(Expression, UMaterialExpression::StaticClass(), References));
		TSharedRef<FJsonObject> Inputs = MakeShared<FJsonObject>();
		for (int32 Index = 0; FExpressionInput* Input = Expression->GetInput(Index); ++Index)
		{
			if (Input->Expression != nullptr)
			{
				Inputs->SetObjectField(Expression->GetInputName(Index).ToString(), Link(*Input));
			}
		}
		Out->SetObjectField(TEXT("inputs"), Inputs);
		TArray<TSharedPtr<FJsonValue>> Outputs;
		for (const FExpressionOutput& Output : Expression->GetOutputs())
		{
			Outputs.Add(MakeShared<FJsonValueString>(Output.OutputName.IsNone() ? TEXT("Output") : Output.OutputName.ToString()));
		}
		Out->SetArrayField(TEXT("outputs"), Outputs);
		return Out;
	}

	/** The material's root inputs, by the names the Rust rules use. */
	TSharedRef<FJsonObject> RootInputs(UMaterial* Material)
	{
		static const TPair<EMaterialProperty, const TCHAR*> Roots[] = {
			{MP_BaseColor, TEXT("BaseColor")}, {MP_Metallic, TEXT("Metallic")}, {MP_Specular, TEXT("Specular")},
			{MP_Roughness, TEXT("Roughness")}, {MP_Anisotropy, TEXT("Anisotropy")}, {MP_EmissiveColor, TEXT("EmissiveColor")},
			{MP_Opacity, TEXT("Opacity")}, {MP_OpacityMask, TEXT("OpacityMask")}, {MP_Normal, TEXT("Normal")},
			{MP_Tangent, TEXT("Tangent")}, {MP_WorldPositionOffset, TEXT("WorldPositionOffset")},
			{MP_SubsurfaceColor, TEXT("SubsurfaceColor")}, {MP_AmbientOcclusion, TEXT("AmbientOcclusion")},
			{MP_Refraction, TEXT("Refraction")}, {MP_PixelDepthOffset, TEXT("PixelDepthOffset")},
		};
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		for (const TPair<EMaterialProperty, const TCHAR*>& Root : Roots)
		{
			const FExpressionInput* Input = Material->GetExpressionInputForProperty(Root.Key);
			if (Input != nullptr && Input->Expression != nullptr)
			{
				Out->SetObjectField(Root.Value, Link(*Input));
			}
		}
		return Out;
	}

	// ---- Body setups -----------------------------------------------------------------------

	const TCHAR* TraceFlagName(ECollisionTraceFlag Flag)
	{
		switch (Flag)
		{
		case CTF_UseSimpleAndComplex: return TEXT("CTF_USE_SIMPLE_AND_COMPLEX");
		case CTF_UseSimpleAsComplex: return TEXT("CTF_USE_SIMPLE_AS_COMPLEX");
		case CTF_UseComplexAsSimple: return TEXT("CTF_USE_COMPLEX_AS_SIMPLE");
		default: return TEXT("CTF_USE_DEFAULT");
		}
	}

	TArray<TSharedPtr<FJsonValue>> Boxes(const FKAggregateGeom& Geom)
	{
		TArray<TSharedPtr<FJsonValue>> Out;
		for (const FKBoxElem& Box : Geom.BoxElems)
		{
			TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
			Json->SetField(TEXT("center"), Vector(Box.Center));
			Json->SetField(TEXT("rotation"), Quat(Box.Rotation.Quaternion()));
			Json->SetNumberField(TEXT("x"), Box.X);
			Json->SetNumberField(TEXT("y"), Box.Y);
			Json->SetNumberField(TEXT("z"), Box.Z);
			Out.Add(MakeShared<FJsonValueObject>(Json));
		}
		return Out;
	}

	TArray<TSharedPtr<FJsonValue>> Spheres(const FKAggregateGeom& Geom)
	{
		TArray<TSharedPtr<FJsonValue>> Out;
		for (const FKSphereElem& Sphere : Geom.SphereElems)
		{
			TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
			Json->SetField(TEXT("center"), Vector(Sphere.Center));
			Json->SetNumberField(TEXT("radius"), Sphere.Radius);
			Out.Add(MakeShared<FJsonValueObject>(Json));
		}
		return Out;
	}

	TArray<TSharedPtr<FJsonValue>> Sphyls(const FKAggregateGeom& Geom)
	{
		TArray<TSharedPtr<FJsonValue>> Out;
		for (const FKSphylElem& Sphyl : Geom.SphylElems)
		{
			TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
			Json->SetField(TEXT("center"), Vector(Sphyl.Center));
			Json->SetField(TEXT("rotation"), Quat(Sphyl.Rotation.Quaternion()));
			Json->SetNumberField(TEXT("radius"), Sphyl.Radius);
			Json->SetNumberField(TEXT("length"), Sphyl.Length);
			Out.Add(MakeShared<FJsonValueObject>(Json));
		}
		return Out;
	}

	TArray<TSharedPtr<FJsonValue>> Convex(const FKAggregateGeom& Geom)
	{
		TArray<TSharedPtr<FJsonValue>> Out;
		for (const FKConvexElem& Hull : Geom.ConvexElems)
		{
			TArray<TSharedPtr<FJsonValue>> Vertices;
			for (const FVector& Vertex : Hull.VertexData)
			{
				Vertices.Add(Vector(Vertex));
			}
			TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
			Json->SetArrayField(TEXT("vertices"), Vertices);
			Out.Add(MakeShared<FJsonValueObject>(Json));
		}
		return Out;
	}

	// ---- Landscapes ------------------------------------------------------------------------

	bool SaveBytes(const FString& Directory, const FString& Name, const TArray<uint8>& Bytes)
	{
		return FFileHelper::SaveArrayToFile(Bytes, *FPaths::Combine(Directory, Name));
	}

	FString Failure(const FString& Message)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetStringField(TEXT("error"), Message);
		return Write(Out);
	}
}

FString UConcordiaExportLibrary::DumpBlueprint(UBlueprint* Blueprint)
{
	if (Blueprint == nullptr)
	{
		return Failure(TEXT("no Blueprint"));
	}
	TSet<FString> References;
	TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
	Out->SetStringField(TEXT("parent_class"), Blueprint->ParentClass ? Blueprint->ParentClass->GetPathName() : FString());
	Out->SetStringField(TEXT("generated_class"), Blueprint->GeneratedClass ? Blueprint->GeneratedClass->GetPathName() : FString());
	TArray<TSharedPtr<FJsonValue>> Components;
	if (Blueprint->SimpleConstructionScript != nullptr)
	{
		for (const USCS_Node* Node : Blueprint->SimpleConstructionScript->GetAllNodes())
		{
			Components.Add(MakeShared<FJsonValueObject>(ComponentTemplate(Node, References)));
		}
	}
	Out->SetArrayField(TEXT("components"), Components);
	TArray<TSharedPtr<FJsonValue>> Variables;
	for (const FBPVariableDescription& Description : Blueprint->NewVariables)
	{
		Variables.Add(MakeShared<FJsonValueObject>(Variable(Description)));
	}
	Out->SetArrayField(TEXT("variables"), Variables);
	TArray<TSharedPtr<FJsonValue>> Graphs;
	AddGraphs(Blueprint->UbergraphPages, TEXT("ubergraph"), Graphs, References);
	AddGraphs(Blueprint->FunctionGraphs, TEXT("function"), Graphs, References);
	AddGraphs(Blueprint->MacroGraphs, TEXT("macro"), Graphs, References);
	Out->SetArrayField(TEXT("graphs"), Graphs);
	TArray<TSharedPtr<FJsonValue>> Timelines;
	for (const UTimelineTemplate* Template : Blueprint->Timelines)
	{
		Timelines.Add(MakeShared<FJsonValueObject>(Timeline(Template)));
	}
	Out->SetArrayField(TEXT("timelines"), Timelines);
	Out->SetArrayField(TEXT("references"), SortedStrings(References));
	return Write(Out);
}

FString UConcordiaExportLibrary::DumpMaterialGraph(UMaterialInterface* Material)
{
	UMaterial* Base = Cast<UMaterial>(Material);
	if (Base == nullptr)
	{
		return Failure(TEXT("not a material (instances are read through MaterialEditingLibrary)"));
	}
	TSet<FString> References;
	TArray<TSharedPtr<FJsonValue>> Expressions;
	for (UMaterialExpression* Each : Base->GetExpressions())
	{
		if (Each != nullptr)
		{
			Expressions.Add(MakeShared<FJsonValueObject>(Expression(Each, References)));
		}
	}
	TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
	Out->SetArrayField(TEXT("expressions"), Expressions);
	Out->SetObjectField(TEXT("root"), RootInputs(Base));
	Out->SetArrayField(TEXT("references"), SortedStrings(References));
	return Write(Out);
}

FString UConcordiaExportLibrary::DumpBodySetup(UStaticMesh* Mesh)
{
	const UBodySetup* Body = Mesh ? Mesh->GetBodySetup() : nullptr;
	if (Body == nullptr)
	{
		return Failure(TEXT("no body setup"));
	}
	TSet<FString> References;
	TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
	Out->SetStringField(TEXT("collision_trace_flag"), TraceFlagName(Body->CollisionTraceFlag));
	Out->SetArrayField(TEXT("boxes"), Boxes(Body->AggGeom));
	Out->SetArrayField(TEXT("spheres"), Spheres(Body->AggGeom));
	Out->SetArrayField(TEXT("sphyls"), Sphyls(Body->AggGeom));
	Out->SetArrayField(TEXT("convex"), Convex(Body->AggGeom));
	Out->SetField(TEXT("phys_material"), AssetRefValue(Body->PhysMaterial));
	if (Body->PhysMaterial != nullptr)
	{
		References.Add(Body->PhysMaterial->GetPathName());
	}
	Out->SetArrayField(TEXT("references"), SortedStrings(References));
	return Write(Out);
}

FString UConcordiaExportLibrary::ExportLandscape(ALandscapeProxy* Landscape, const FString& Directory)
{
	ULandscapeInfo* Info = Landscape ? Landscape->GetLandscapeInfo() : nullptr;
	int32 MinX = 0, MinY = 0, MaxX = 0, MaxY = 0;
	if (Info == nullptr || !Info->GetLandscapeExtent(MinX, MinY, MaxX, MaxY))
	{
		return Failure(TEXT("no landscape extent"));
	}
	const int32 Width = MaxX - MinX + 1;
	const int32 Height = MaxY - MinY + 1;
	const FString Name = Landscape->GetName();
	FLandscapeEditDataInterface Edit(Info);
	TArray<uint16> Heights;
	Heights.SetNumZeroed(Width * Height);
	Edit.GetHeightDataFast(MinX, MinY, MaxX, MaxY, Heights.GetData(), 0);
	// Little-endian on every platform Unreal's editor runs on.
	TArray<uint8> HeightBytes(reinterpret_cast<const uint8*>(Heights.GetData()), Heights.Num() * sizeof(uint16));
	const FString HeightFile = Name + TEXT(".height.r16");
	if (!SaveBytes(Directory, HeightFile, HeightBytes))
	{
		return Failure(TEXT("could not write ") + HeightFile);
	}
	TArray<TSharedPtr<FJsonValue>> Layers;
	for (const FLandscapeInfoLayerSettings& Layer : Info->Layers)
	{
		ULandscapeLayerInfoObject* LayerInfo = Layer.LayerInfoObj;
		if (LayerInfo == nullptr)
		{
			continue;
		}
		TArray<uint8> Weights;
		Weights.SetNumZeroed(Width * Height);
		Edit.GetWeightDataFast(LayerInfo, MinX, MinY, MaxX, MaxY, Weights.GetData(), 0);
		const FString LayerName = Layer.GetLayerName().ToString();
		const FString WeightFile = Name + TEXT(".") + LayerName + TEXT(".weight.r8");
		if (!SaveBytes(Directory, WeightFile, Weights))
		{
			return Failure(TEXT("could not write ") + WeightFile);
		}
		TSharedRef<FJsonObject> Json = MakeShared<FJsonObject>();
		Json->SetStringField(TEXT("name"), LayerName);
		Json->SetStringField(TEXT("weightmap"), WeightFile);
		Json->SetStringField(TEXT("format"), TEXT("r8"));
		Layers.Add(MakeShared<FJsonValueObject>(Json));
	}
	TSet<FString> References;
	UMaterialInterface* Material = Landscape->GetLandscapeMaterial();
	if (Material != nullptr)
	{
		References.Add(Material->GetPathName());
	}
	TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
	Out->SetArrayField(TEXT("resolution"), {MakeShared<FJsonValueNumber>(Width), MakeShared<FJsonValueNumber>(Height)});
	Out->SetArrayField(TEXT("quads"), {MakeShared<FJsonValueNumber>(Width - 1), MakeShared<FJsonValueNumber>(Height - 1)});
	Out->SetStringField(TEXT("heightmap"), HeightFile);
	Out->SetStringField(TEXT("height_format"), TEXT("r16le"));
	// Unreal's landscape convention: z (cm) = (h - 32768) / 128 * the actor's Z scale.
	Out->SetNumberField(TEXT("height_zero"), 32768);
	Out->SetNumberField(TEXT("height_per_unit"), 128);
	Out->SetArrayField(TEXT("layers"), Layers);
	Out->SetField(TEXT("material"), AssetRefValue(Material));
	Out->SetArrayField(TEXT("references"), SortedStrings(References));
	return Write(Out);
}
